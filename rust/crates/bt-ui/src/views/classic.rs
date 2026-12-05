// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/classic.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Replaces ui/mainWindow.ui

//! The classic desktop look: the Qt Fusion frame the Brewtarget user knows.
//!
//! A menu bar and toolbar across the top, the tree of recipes and ingredients down the left,
//! and the open recipe (or catalogue) in the space that is left.  This is the eventual desktop
//! application's default presentation.

use dioxus::prelude::*;

use crate::t;

use crate::Client;
use crate::route::Route;

use super::context;
use super::dialog::{DialogKind, use_dialog};
use super::icon;
use super::tree::{self, Tree};
use super::{Which, tools};

/// One entry in a menu: a link, an action that opens a dialog, or a disabled placeholder.
enum Item {
    Link {
        to: Route,
        label: String,
        icon: Option<Asset>,
    },
    Dialog {
        kind: DialogKind,
        label: String,
        icon: Option<Asset>,
    },
    Disabled {
        label: String,
        icon: Option<Asset>,
    },
    /// Signing out, which is neither a place to go nor a dialog to open.
    SignOut {
        label: String,
        icon: Option<Asset>,
    },
}

/// The five menus, in the Qt order: File, Edit, View, Tools, About.
///
/// `signed_in` is false on a server without accounts, where the File menu has nothing to say
/// about them: there is nobody to be and nothing to sign out of.
fn menus(signed_in: bool, is_admin: bool) -> Vec<(String, Vec<Item>)> {
    let mut tools_menu = Vec::new();
    for tool in tools::Tool::ALL {
        tools_menu.push(Item::Dialog {
            kind: DialogKind::Tool { tool },
            label: tool.title().to_owned(),
            icon: Some(icon::tool(tool)),
        });
    }
    tools_menu.push(Item::Link {
        to: Route::Timers {},
        label: t!("classic-timers"),
        icon: Some(icon::named("timers")),
    });

    let mut view_menu = Vec::new();
    for which in Which::ALL {
        view_menu.push(Item::Link {
            to: Route::Catalogue { which },
            label: which.title(),
            icon: Some(icon::tree_tab(which)),
        });
    }
    view_menu.push(Item::Dialog {
        kind: DialogKind::Inventory,
        label: t!("classic-inventory"),
        icon: Some(icon::named("inventory")),
    });

    let mut file_menu = vec![
        Item::Dialog {
            kind: DialogKind::Recipe { id: None },
            label: t!("classic-new-recipe"),
            icon: Some(icon::named("new")),
        },
        Item::Link { to: Route::Transfer {}, label: t!("classic-import-export"), icon: Some(icon::named("import")) },
    ];
    if signed_in {
        file_menu.push(Item::Link {
            to: Route::Account {},
            label: t!("nav-account"),
            icon: Some(icon::named("options")),
        });
        file_menu.push(Item::Link {
            to: Route::Library {},
            label: t!("nav-library"),
            icon: Some(icon::named("options")),
        });
        if is_admin {
            file_menu.push(Item::Link {
                to: Route::Accounts {},
                label: t!("nav-accounts"),
                icon: Some(icon::named("options")),
            });
            file_menu.push(Item::Link {
                to: Route::Audit {},
                label: t!("nav-audit"),
                icon: Some(icon::named("options")),
            });
        }
        file_menu.push(Item::SignOut { label: t!("account-sign-out"), icon: None });
    }

    vec![
        (t!("classic-menu-file"), file_menu),
        (
            t!("classic-menu-edit"),
            vec![
                Item::Disabled { label: t!("common-duplicate"), icon: Some(icon::named("duplicate")) },
                Item::Disabled { label: t!("classic-copy-text"), icon: Some(icon::named("copy-text")) },
                Item::Disabled { label: t!("classic-undo"), icon: None },
                Item::Disabled { label: t!("classic-redo"), icon: None },
                Item::Dialog {
                    kind: DialogKind::Options,
                    label: t!("classic-options"),
                    icon: Some(icon::named("options")),
                },
            ],
        ),
        (t!("classic-menu-view"), view_menu),
        (t!("classic-menu-tools"), tools_menu),
        (
            t!("classic-menu-about"),
            vec![Item::Dialog {
                kind: DialogKind::About,
                label: t!("classic-about-brewtarget"),
                icon: Some(icon::named("about")),
            }],
        ),
    ]
}

/// The menu bar across the top, emulating the Qt one: click a title to open its menu, hover a
/// sibling to switch, click away or press Escape to close.
#[component]
fn MenuBar() -> Element {
    let mut open = use_signal(|| Option::<usize>::None);
    let mut dialog = use_dialog();
    let client = use_context::<crate::client::Client>();
    let session = super::session::Session(use_context::<Signal<super::session::SessionState>>());
    let whoever = session.get().me;
    let menus = menus(whoever.is_some(), whoever.as_ref().map(crate::client::Me::is_admin).unwrap_or(false));

    rsx! {
        nav { class: "bt-menubar", aria_label: t!("nav-menu"),
            for (index, (title, items)) in menus.into_iter().enumerate() {
                div { class: "bt-menubar-menu", key: "{title}",
                    button {
                        r#type: "button",
                        class: if open() == Some(index) { "bt-menubar-item bt-open" } else { "bt-menubar-item" },
                        aria_haspopup: "menu",
                        aria_expanded: "{open() == Some(index)}",
                        onclick: move |_| open.set(if open() == Some(index) { None } else { Some(index) }),
                        onmouseenter: move |_| {
                            if open().is_some() && open() != Some(index) {
                                open.set(Some(index));
                            }
                        },
                        "{title}"
                    }
                    if open() == Some(index) {
                        div { class: "bt-menu-panel", role: "menu",
                            for item in items {
                                match item {
                                    Item::Link { to, label, icon } => rsx! {
                                        Link {
                                            to,
                                            class: "bt-menu-item",
                                            role: "menuitem",
                                            onclick: move |_| open.set(None),
                                            if let Some(src) = icon {
                                                icon::Icon { src, alt: label.clone(), size: "1rem" }
                                            }
                                            "{label}"
                                        }
                                    },
                                    Item::Dialog { kind, label, icon } => rsx! {
                                        button {
                                            r#type: "button",
                                            class: "bt-menu-item",
                                            role: "menuitem",
                                            onclick: move |_| {
                                                dialog.set(Some(kind.clone()));
                                                open.set(None);
                                            },
                                            if let Some(src) = icon {
                                                icon::Icon { src, alt: label.clone(), size: "1rem" }
                                            }
                                            "{label}"
                                        }
                                    },
                                    Item::SignOut { label, icon } => rsx! {
                                        button {
                                            r#type: "button",
                                            class: "bt-menu-item",
                                            role: "menuitem",
                                            onclick: {
                                                let client = client.clone();
                                                move |_| {
                                                    super::session::sign_out(client.clone(), session);
                                                    open.set(None);
                                                }
                                            },
                                            if let Some(src) = icon {
                                                icon::Icon { src, alt: label.clone(), size: "1rem" }
                                            }
                                            "{label}"
                                        }
                                    },
                                    Item::Disabled { label, icon } => rsx! {
                                        span { class: "bt-menu-item bt-disabled", aria_disabled: "true",
                                            if let Some(src) = icon {
                                                icon::Icon { src, alt: label.clone(), size: "1rem" }
                                            }
                                            "{label}"
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
        }
        if open().is_some() {
            div { class: "bt-menu-backdrop", onclick: move |_| open.set(None) }
        }
    }
}

/// The catalogue sections in the order the Qt toolbar has them.
const SECTIONS: [Which; 10] = [
    Which::Equipments,
    Which::Mashes,
    Which::Boils,
    Which::Fermentations,
    Which::Styles,
    Which::Fermentables,
    Which::Hops,
    Which::Miscs,
    Which::Yeasts,
    Which::Waters,
];

/// One icon button in the toolbar, labelled by a tooltip.
#[component]
fn ToolButton(
    src: Asset,
    title: String,
    #[props(default = false)] disabled: bool,
    on_click: EventHandler<()>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "bt-toolbtn",
            title: "{title}",
            aria_label: "{title}",
            disabled,
            onclick: move |_| on_click.call(()),
            icon::Icon { src, alt: title.clone(), size: "1.2rem" }
        }
    }
}

/// The toolbar under the menu bar: the Qt icon bar -- new, delete, copy, the catalogue
/// sections, inventory, the tools and brew.
#[component]
fn Toolbar() -> Element {
    let route = use_route::<Route>();
    let navigator = use_navigator();
    let mut dialog = use_dialog();
    let client = use_context::<Client>();
    let mut confirming = use_signal(|| false);

    // Delete, copy and brew act on the recipe that is open in the pane.
    let recipe_id = match route {
        Route::Recipe { id } => Some(id),
        _ => None,
    };

    let delete = use_callback(move |_| {
        let Some(id) = recipe_id else { return };
        if !confirming() {
            confirming.set(true);
            return;
        }
        let client = client.clone();
        let mut confirming = confirming;
        let mut dialog = dialog;
        spawn(async move {
            let _ = client.remove_recipe(id).await;
            confirming.set(false);
            dialog.set(None);
        });
    });

    let open_recipe = use_callback(move |_| {
        if let Some(id) = recipe_id {
            navigator.push(Route::Recipe { id });
        }
    });

    rsx! {
        div { class: "bt-toolbar",
            ToolButton { src: icon::named("new"), title: t!("classic-new-recipe"), on_click: move |_| dialog.set(Some(DialogKind::Recipe { id: None })) }
            if confirming() {
                span { class: "bt-confirm",
                    {t!("recipe-delete-confirm")}
                    button { r#type: "button", class: "bt-danger", onclick: move |_| delete.call(()), {t!("classic-yes")} }
                    button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), {t!("common-no")} }
                }
            } else {
                ToolButton { src: icon::named("delete"), title: t!("recipe-editor-delete-recipe"), disabled: recipe_id.is_none(), on_click: delete }
            }
            span { class: "bt-toolsep" }
            ToolButton { src: icon::named("copy-text"), title: t!("classic-copy-recipe-text"), disabled: recipe_id.is_none(), on_click: open_recipe }
            span { class: "bt-toolsep" }
            for which in SECTIONS {
                ToolButton { key: "{which}", src: icon::tree_tab(which), title: which.title(), on_click: move |_| { navigator.push(Route::Catalogue { which }); } }
            }
            span { class: "bt-toolsep" }
            ToolButton { src: icon::named("inventory"), title: t!("nav-inventory"), on_click: move |_| dialog.set(Some(DialogKind::Inventory)) }
            span { class: "bt-toolsep" }
            for tool in tools::Tool::ALL {
                ToolButton { key: "{tool}", src: icon::tool(tool), title: tool.title(), on_click: move |_| dialog.set(Some(DialogKind::Tool { tool })) }
            }
            ToolButton { src: icon::named("timers"), title: t!("nav-timers"), on_click: move |_| { navigator.push(Route::Timers {}); } }
            span { class: "bt-toolsep" }
            ToolButton { src: icon::named("brew"), title: t!("classic-brew"), disabled: recipe_id.is_none(), on_click: open_recipe }
        }
    }
}

/// The whole classic frame.
#[component]
pub fn ClassicShell() -> Element {
    // The tree strip's width, draggable like the Qt splitter between the trees and the pane.
    let mut tree_width = use_signal(|| 352.0f64);
    let mut dragging = use_signal(|| false);

    rsx! {
        div { class: "bt-classic",
            MenuBar {}
            Toolbar {}
            div { class: "bt-classic-body",
                TreeStrip { width: tree_width() }
                div { class: "bt-splitter", role: "separator", onpointerdown: move |_| dragging.set(true) }
                section { class: "bt-classic-pane", Outlet::<Route> {} }
            }
            // Shown only while the splitter is being dragged, but always in the page: a listener
            // on an element created half way through the gesture does not reliably see the
            // release that ends it.
            div {
                class: if dragging() { "bt-drag-overlay bt-dragging" } else { "bt-drag-overlay" },
                onpointermove: move |event| {
                    if dragging() {
                        let x = event.data().client_coordinates().x;
                        tree_width.set(x.clamp(160.0, 600.0));
                    }
                },
                onpointerup: move |_| dragging.set(false),
                onpointercancel: move |_| dragging.set(false),
            }
        }
    }
}

/// The tree strip down the left: the wordmark, then the Qt west-tab strip (icon-only tabs stacked
/// vertically, as `tabWidget_Trees` has them) and the tree for the chosen one.
#[component]
fn TreeStrip(width: f64) -> Element {
    let mut tab = use_signal(|| 0usize);

    rsx! {
        aside { class: "bt-tree-strip", style: "width: {width}px",
            img { class: "bt-strip-wordmark", src: "{icon::wordmark()}", alt: t!("nav-brewtarget") }
            div { class: "bt-strip-body",
                div { class: "bt-strip-tabs", role: "tablist", aria_orientation: "vertical",
                    button {
                        r#type: "button",
                        role: "tab",
                        class: if tab() == 0 { "bt-strip-tab bt-chosen" } else { "bt-strip-tab" },
                        title: t!("nav-recipes"),
                        aria_label: t!("nav-recipes"),
                        aria_selected: "{tab() == 0}",
                        onclick: move |_| tab.set(0),
                        icon::Icon { src: icon::logo(), alt: t!("nav-recipes"), size: "1.1rem" }
                    }
                    for (index, which) in Which::ALL.into_iter().enumerate() {
                        button {
                            key: "{which}",
                            r#type: "button",
                            role: "tab",
                            class: if tab() == index + 1 { "bt-strip-tab bt-chosen" } else { "bt-strip-tab" },
                            title: which.title(),
                            aria_label: which.title(),
                            aria_selected: "{tab() == index + 1}",
                            onclick: move |_| tab.set(index + 1),
                            icon::Icon { src: icon::tree_tab(which), alt: which.title(), size: "1.1rem" }
                        }
                    }
                }
                div { class: "bt-strip-tree",
                    if tab() == 0 {
                        RecipeTree {}
                    } else {
                        for (index, which) in Which::ALL.into_iter().enumerate() {
                            if tab() == index + 1 {
                                CatalogueTree { which }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The recipe tree for the strip.
#[component]
fn RecipeTree() -> Element {
    let client = use_context::<Client>();
    // Bumped by the context menu when it has changed something, which is what makes the tree
    // show the new folder or the gone recipe without a reload.
    let generation = use_signal(|| 0u32);
    use_context_provider(|| context::TreeRefresh::new(generation));
    let folders = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            let _ = generation();
            async move { client.folders("recipe").await.unwrap_or_default() }
        }
    });
    let recipes = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            let _ = generation();
            async move { client.recipe_list().await.unwrap_or_default() }
        }
    });
    // Every row, snapshots included, so the "Snapshots" column can count ancestors.
    let all_rows = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.recipe_rows().await.unwrap_or_default() }
        }
    });
    let styles = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.styles().await.unwrap_or_default() }
        }
    });

    match (
        &*folders.read_unchecked(),
        &*recipes.read_unchecked(),
        &*all_rows.read_unchecked(),
        &*styles.read_unchecked(),
    ) {
        (Some(folders), Some(recipes), Some(all_rows), Some(styles)) => {
            let live: Vec<_> = recipes.iter().filter(|row| !row.deleted.unwrap_or(false)).cloned().collect();
            let snapshots = tree::ancestor_counts(all_rows);
            let style_names: std::collections::BTreeMap<i32, String> =
                styles.iter().filter_map(|style| Some((style.id, style.name.clone()?))).collect();
            rsx! {
                Tree {
                    kind: "recipes",
                    of: context::TreeOf::Recipes,
                    columns: tree::recipe_columns(),
                    nodes: tree::recipe_tree(folders, &live, &snapshots, &style_names),
                }
            }
        }
        _ => rsx! { p { class: "bt-loading", {t!("classic-loading")} } },
    }
}

/// One catalogue's tree for the strip.
#[component]
fn CatalogueTree(which: Which) -> Element {
    let client = use_context::<Client>();
    let table = which.table();
    let generation = use_signal(|| 0u32);
    use_context_provider(|| context::TreeRefresh::new(generation));
    let folders = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            let _ = generation();
            async move { client.folders(table).await.unwrap_or_default() }
        }
    });
    let rows = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            let _ = generation();
            async move { client.rows(table).await.unwrap_or_default() }
        }
    });

    match (&*folders.read_unchecked(), &*rows.read_unchecked()) {
        (Some(folders), Some(rows)) => {
            rsx! {
                Tree {
                    kind: "{which:?}",
                    of: context::TreeOf::Catalogue(which),
                    columns: tree::catalogue_columns(which),
                    nodes: tree::catalogue_tree(which, folders, rows),
                }
            }
        }
        _ => rsx! { p { class: "bt-loading", {t!("classic-loading")} } },
    }
}
