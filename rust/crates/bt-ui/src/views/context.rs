// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/context.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/widgets/CommonContextMenus.h and src/trees/TreeViewBase.h

//! The right-click menu on a tree, as `CommonContextMenus` builds it.
//!
//! The Qt trees and catalogues share one menu: a `New` submenu, then the things you can do to
//! what is under the cursor, then import and export, and -- for recipes -- a `Snapshots` submenu
//! and `Brew It!`.  Which entries appear and which are greyed out depends on what kind of thing
//! the tree holds and on what the click landed on, exactly as `showContextMenu` decides it.
//!
//! What is not ported, and why:
//!
//! * **Merge selected.** `CommonContextMenus` puts it at the bottom and calls it "a bit of an
//!   edge case (mostly for people migrating from old versions of the software)".  It needs a
//!   server-side merge of two rows and everything referring to them, which nothing else wants.
//! * **Detach Recipe** (`orphanRecipe`).  Breaking a recipe out of its ancestry is a write the
//!   API's version guard is built to prevent; offering it here would mean a way round that
//!   guard, which is a decision about versioning rather than a menu entry.
//! * **Export of the selection.**  `/api/export` writes the whole library; exporting a chosen
//!   few is a different endpoint, not a different button.  The entry therefore opens the
//!   import/export screen rather than claiming to export only what is selected.
//! * **The brew log menu** (`Brew again`, `Change date`).  Our tree files recipes in folders but
//!   does not nest their brew logs under them, so there is nothing to right-click; the recipe's
//!   own Brew Log tab has both.
//! * **Moving things between folders.**  Qt does it by dragging, which §8c records as a
//!   deliberate omission; a folder is set on the thing itself, where the editor shows it.

use dioxus::prelude::*;

use crate::t;
use dioxus::router::Navigator;
use serde_json::{Map, Value};

use super::Which;
use super::dialog::{DialogKind, use_dialog};
use super::editor::Editing;
use crate::Client;
use crate::route::Route;

/// Which tree the menu was asked for: the recipes, or one of the catalogues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeOf {
    Recipes,
    Catalogue(Which),
}

impl TreeOf {
    /// The table a tree's folders live in.  There is one per kind of thing, as the schema has
    /// them: `folder_for_recipe`, `folder_for_hop` and so on.
    fn folder_table(self) -> String {
        format!("folder_for_{}", self.table())
    }

    /// The table the tree's own things live in, which is also what names their folders.
    pub fn table(self) -> &'static str {
        match self {
            Self::Recipes => "recipe",
            Self::Catalogue(which) => which.table(),
        }
    }

    /// What one of them is called, which is what the `New` submenu's first entry says --
    /// `NE::localisedName()` in `retranslateUi`.
    pub fn singular(self) -> String {
        match self {
            Self::Recipes => t!("context-recipe"),
            Self::Catalogue(which) => which.singular(),
        }
    }

    /// Whether these are things a recipe is made *of*, which is what decides between "Add to
    /// recipe" and "Set for recipe", and whether there are stock purchases of them.
    fn ingredient(self) -> Option<super::Addable> {
        match self {
            Self::Catalogue(Which::Fermentables) => Some(super::Addable::Fermentable),
            Self::Catalogue(Which::Hops) => Some(super::Addable::Hop),
            Self::Catalogue(Which::Miscs) => Some(super::Addable::Misc),
            Self::Catalogue(Which::Yeasts) => Some(super::Addable::Yeast),
            _ => None,
        }
    }

    /// The stock screens' name for the same four.
    fn stock(self) -> Option<super::stock::StockKind> {
        match self {
            Self::Catalogue(Which::Fermentables) => Some(super::stock::StockKind::Fermentables),
            Self::Catalogue(Which::Hops) => Some(super::stock::StockKind::Hops),
            Self::Catalogue(Which::Miscs) => Some(super::stock::StockKind::Miscs),
            Self::Catalogue(Which::Yeasts) => Some(super::stock::StockKind::Yeasts),
            _ => None,
        }
    }

    /// Which column of `recipe` points at one of these, for "Set for recipe".
    fn recipe_column(self) -> Option<&'static str> {
        match self {
            Self::Catalogue(Which::Styles) => Some("style_id"),
            Self::Catalogue(Which::Equipments) => Some("equipment_id"),
            Self::Catalogue(Which::Mashes) => Some("mash_id"),
            Self::Catalogue(Which::Boils) => Some("boil_id"),
            Self::Catalogue(Which::Fermentations) => Some("fermentation_id"),
            _ => None,
        }
    }
}

/// What the click landed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// One of the tree's own things.
    Item { id: i32, label: String, folder: Option<String> },
    /// A folder: the path reaches it, the name is the last part of that path.
    Folder { id: i32, name: String, path: String },
    /// Empty space.  `showContextMenu` deliberately still shows the menu here: "that, eg, can
    /// make it hard to create folders at root level".
    Nothing,
}

impl Target {
    fn item(&self) -> Option<i32> {
        match self {
            Self::Item { id, .. } => Some(*id),
            _ => None,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Item { label, .. } => label.clone(),
            Self::Folder { name, .. } => name.clone(),
            Self::Nothing => String::new(),
        }
    }

    /// The folder a new folder made here belongs under.
    fn parent(&self) -> Option<String> {
        match self {
            Self::Item { folder, .. } => folder.clone(),
            Self::Folder { path, .. } => Some(path.clone()),
            Self::Nothing => None,
        }
    }
}

/// Bumped when a menu action changes what a tree is showing, so that the tree fetches again.
///
/// Provided by whatever fetched the tree's rows; the menu asks for it and does without if it is
/// not there, which is what keeps the menu usable from a screen that has no refreshing to do.
#[derive(Clone, Copy)]
pub struct TreeRefresh(Signal<u32>);

impl TreeRefresh {
    pub fn new(counter: Signal<u32>) -> Self {
        Self(counter)
    }

    pub fn again(&mut self) {
        self.0 += 1;
    }
}

/// What a menu entry does when it is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    NewItem,
    NewFolder,
    NewStockPurchase,
    AddToRecipe,
    SetForRecipe,
    Edit,
    Copy,
    Delete,
    Rename,
    ShowStockPurchases,
    Transfer,
    Snapshots { show: bool },
    Snapshot,
    BrewIt,
}

impl Act {
    /// Whether choosing it asks for a word first, rather than doing it at once.
    fn asks(&self) -> Option<String> {
        match self {
            Self::NewFolder => Some(t!("context-name-of-the-new-folder")),
            Self::Rename => Some(t!("context-new-name")),
            _ => None,
        }
    }
}

/// One line of the menu.
enum Entry {
    Act {
        label: String,
        enabled: bool,
        act: Act,
    },
    /// A file to save rather than something to do: the browser's own download, as the transfer
    /// screen offers it, so that exporting one recipe needs no dialog of its own.
    Download {
        label: String,
        href: String,
        file: String,
    },
    Submenu {
        label: String,
        entries: Vec<Entry>,
    },
    Separator,
}

fn act(label: impl Into<String>, enabled: bool, act: Act) -> Entry {
    Entry::Act { label: label.into(), enabled, act }
}

/// The menu `CommonContextMenus` builds, in its order, for this tree and this target.
fn entries(
    of: TreeOf,
    target: &Target,
    recipe: &RecipeState,
    showing_snapshots: bool,
    exports: Vec<Entry>,
) -> Vec<Entry> {
    let ingredient = of.ingredient().is_some();
    let one = target.item().is_some();
    let recipes = matches!(of, TreeOf::Recipes);

    let mut new = vec![act(of.singular(), true, Act::NewItem), act(t!("recipe-editor-folder"), true, Act::NewFolder)];
    if ingredient {
        new.push(act(t!("context-stock-purchase"), true, Act::NewStockPurchase));
    }

    let mut out = vec![Entry::Submenu { label: t!("context-new"), entries: new }];

    if !recipes {
        out.push(Entry::Separator);
        // "Add to recipe" for the things a recipe is made of, "Set for recipe" for the things it
        // refers to -- `retranslateUi` picks between the two the same way.
        // Water is the one catalogue that is neither: a recipe's water is worked out on its own
        // tab rather than pointed at, so there is nothing to set.
        if let Some((label, action)) = if ingredient {
            Some((t!("context-add-to-recipe"), Act::AddToRecipe))
        } else if of.recipe_column().is_some() {
            Some((t!("context-set-for-recipe"), Act::SetForRecipe))
        } else {
            None
        } {
            out.push(act(label, one && recipe.open.is_some(), action));
        }
    }

    out.push(Entry::Separator);
    if !recipes {
        out.push(act(t!("classic-menu-edit"), one, Act::Edit));
    }
    out.push(act(t!("context-copy"), one, Act::Copy));
    let folder = matches!(target, Target::Folder { .. });
    // "You cannot delete a locked recipe (or locked mash etc)."
    out.push(act(t!("common-delete"), (one && !recipe.locked) || folder, Act::Delete));
    // `(selected.numPrimary + selected.numFolders) == 1`.
    out.push(act(t!("context-rename"), one || folder, Act::Rename));

    if ingredient {
        out.push(Entry::Separator);
        out.push(act(t!("context-show-stock-purchases"), one, Act::ShowStockPurchases));
    }

    out.push(Entry::Separator);
    // With a recipe under the cursor, "Export" writes that recipe: it carries the style,
    // equipment and schedules it names and the ingredients it adds, so a file with one recipe
    // in it stands on its own.  With anything else under the cursor there is no one thing to
    // write, so the entry opens the screen that writes the library.
    if exports.is_empty() {
        out.push(act(t!("context-export-to-dotbeer-beerxml-or-beerjson"), true, Act::Transfer));
    } else {
        out.push(Entry::Submenu { label: t!("context-export"), entries: exports });
    }
    out.push(act(t!("context-import-from-dotbeer-beerxml-or-beerjson"), true, Act::Transfer));

    if recipes {
        out.push(Entry::Separator);
        out.push(Entry::Submenu {
            label: t!("context-snapshots"),
            entries: vec![
                act(t!("context-show-snapshots"), !showing_snapshots, Act::Snapshots { show: true }),
                act(t!("context-hide-snapshots"), showing_snapshots, Act::Snapshots { show: false }),
                // "We don't want to be able to spawn ancestors directly."
                act(t!("context-snapshot-recipe"), one && !recipe.has_descendants, Act::Snapshot),
            ],
        });
        out.push(act(t!("context-brew-it"), one, Act::BrewIt));
    }

    out
}

/// What the recipe under the cursor is, for the entries the Qt menu greys out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct RecipeState {
    locked: bool,
    has_descendants: bool,
    /// The recipe open in the pane, which is what "Add to recipe" adds to.
    open: Option<i32>,
}

/// Open something the way the theme opens things: a dialog in the classic frame, a screen of its
/// own in the modern one.  The same choice `views::dialog::Open` makes for a button.
fn open(classic: bool, dialog: &mut Signal<Option<DialogKind>>, navigator: Navigator, kind: DialogKind, route: Route) {
    if classic {
        dialog.set(Some(kind));
    } else {
        navigator.push(route);
    }
}

/// One line of the menu, drawn.  `named` is what the row under the cursor is called, which is
/// what a rename starts from.
fn view(
    entry: Entry,
    named: String,
    run: Callback<(Act, String)>,
    mut asking: Signal<Option<(Act, String)>>,
) -> Element {
    match entry {
        Entry::Separator => rsx! { div { class: "bt-context-rule" } },
        Entry::Download { label, href, file } => rsx! {
            a { class: "bt-context-item", href: "{href}", download: "{file}", "{label}" }
        },
        Entry::Act { label, enabled, act } => rsx! {
            button {
                r#type: "button",
                class: "bt-context-item",
                disabled: !enabled,
                onclick: move |_| {
                    // Two of them want a word typed first; the rest happen at once.
                    if act.asks().is_some() {
                        // A rename starts from the name it has; a new folder starts from nothing.
                        let from = if matches!(act, Act::Rename) { named.clone() } else { String::new() };
                        asking.set(Some((act.clone(), from)));
                    } else {
                        run((act.clone(), String::new()));
                    }
                },
                "{label}"
            }
        },
        Entry::Submenu { label, entries } => rsx! {
            div { class: "bt-context-sub",
                button { r#type: "button", class: "bt-context-item bt-context-more", disabled: false,
                    "{label}"
                    span { class: "bt-context-arrow", "▸" }
                }
                div { class: "bt-context bt-context-panel",
                    for entry in entries {
                        {view(entry, named.clone(), run, asking)}
                    }
                }
            }
        },
    }
}

/// The right-click menu, at the point it was asked for.
///
/// `TreeViewBase::doContextMenu` works out what is under the cursor and hands it to
/// `showContextMenu`, which enables and disables entries and then runs the menu.  The same two
/// steps are here: `entries` decides what is offered, and this runs whichever is chosen.
#[component]
pub fn TreeContextMenu(of: TreeOf, x: f64, y: f64, target: Target, on_close: EventHandler<()>) -> Element {
    let client = use_context::<Client>();
    let navigator = use_navigator();
    let dialog = use_dialog();
    let classic = use_context::<crate::theme::ThemeState>().theme() == "classic";
    let route = use_route::<Route>();
    let tree = try_consume_context::<TreeRefresh>();
    let mut problem = use_signal(|| Option::<String>::None);
    let asking = use_signal(|| Option::<(Act, String)>::None);

    let chosen = target.item();
    let recipes = matches!(of, TreeOf::Recipes);

    // What the Qt menu greys out depends on the recipe under the cursor.  Until that is known
    // nothing is greyed out, and the server is left to refuse what it will not do -- which it
    // does anyway, the lock and the version guard both being enforced there.
    let state = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move {
                let Some(id) = chosen.filter(|_| recipes) else { return (false, false) };
                let locked = client.recipe(id).await.map(|recipe| recipe.is_locked()).unwrap_or(false);
                let descendants = client.descendants(id).await.map(|rows| !rows.is_empty()).unwrap_or(false);
                (locked, descendants)
            }
        }
    });
    let prefs = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.preferences().await.unwrap_or_default() }
        }
    });

    let showing = prefs
        .read_unchecked()
        .as_ref()
        .and_then(|prefs| prefs.get("show_snapshots").and_then(Value::as_bool))
        .unwrap_or(false);
    let (locked, has_descendants) = state.read_unchecked().unwrap_or((false, false));
    let recipe = RecipeState {
        locked,
        has_descendants,
        // What "Add to recipe" and "Set for recipe" act on is the recipe open in the pane, as
        // `MainWindow::addSelectedToRecipe` acts on the one open in the window.
        open: match route {
            Route::Recipe { id } => Some(id),
            _ => None,
        },
    };

    let run = use_callback({
        let client = client.clone();
        let target = target.clone();
        move |(action, typed): (Act, String)| {
            problem.set(None);
            perform(Context {
                client: client.clone(),
                of,
                target: target.clone(),
                open_recipe: recipe.open,
                classic,
                navigator,
                dialog,
                tree,
                problem,
                on_close,
                action,
                typed,
            });
        }
    });

    // The three formats, each writing the recipe under the cursor -- and nothing at all where
    // there is no single recipe to write.
    let exports: Vec<Entry> = match (recipes, chosen) {
        (true, Some(id)) => {
            let stem = target.label().replace(['/', '\\'], "-");
            let stem = if stem.trim().is_empty() { format!("recipe-{id}") } else { stem };
            super::transfer::FORMATS
                .iter()
                .map(|(format, label, file)| {
                    let extension = file.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("beer");
                    Entry::Download {
                        label: (*label).to_owned(),
                        href: client.export_recipe_url(format, id),
                        file: format!("{stem}.{extension}"),
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    };

    let offered = entries(of, &target, &recipe, showing, exports);

    rsx! {
        div {
            class: "bt-context-backdrop",
            // A click anywhere else puts the menu away, which is what dismisses a `QMenu`.
            onclick: move |_| on_close.call(()),
            // The right button only stops the browser's own menu here.  It deliberately does not
            // close this one: the press that opened the menu is followed by a `contextmenu` that
            // lands on this sheet, and closing on it would shut the menu in the same gesture
            // that opened it.
            oncontextmenu: move |event| event.prevent_default(),
        }
        div {
            class: "bt-context",
            style: "--bt-menu-x: {x}px; --bt-menu-y: {y}px",
            tabindex: "-1",
            autofocus: true,
            // A menu closes on Escape, as a `QMenu` does.
            onkeydown: move |event| {
                if event.key() == Key::Escape {
                    on_close.call(());
                }
            },
            // The browser's own menu must not appear over this one.
            oncontextmenu: move |event| event.prevent_default(),
            if let Some((action, typed)) = asking() {
                Ask { action, typed, asking, run }
            } else {
                for entry in offered {
                    {view(entry, target.label(), run, asking)}
                }
            }
            if let Some(message) = problem() {
                p { class: "bt-context-problem", "{message}" }
            }
        }
    }
}

/// The box that asks for a name, for the two entries that need one.
#[component]
fn Ask(action: Act, typed: String, asking: Signal<Option<(Act, String)>>, run: Callback<(Act, String)>) -> Element {
    let mut asking = asking;
    let prompt = action.asks().unwrap_or_default();
    let submit = {
        let action = action.clone();
        move |_| {
            let Some((_, typed)) = asking() else { return };
            asking.set(None);
            run((action.clone(), typed));
        }
    };
    let keyed = {
        let action = action.clone();
        move |event: KeyboardEvent| {
            if event.key() == Key::Enter {
                let Some((_, typed)) = asking() else { return };
                asking.set(None);
                run((action.clone(), typed));
            }
        }
    };

    rsx! {
        div { class: "bt-context-ask",
            label { "{prompt}" }
            input {
                autofocus: true,
                value: "{typed}",
                oninput: move |event| asking.set(Some((action.clone(), event.value()))),
                onkeydown: keyed,
            }
            button { r#type: "button", class: "bt-primary", onclick: submit, {t!("context-ok")} }
        }
    }
}

/// Everything doing one of these needs.  Gathered into a struct because the alternative is a
/// function of a dozen arguments.
struct Context {
    client: Client,
    of: TreeOf,
    target: Target,
    open_recipe: Option<i32>,
    classic: bool,
    navigator: Navigator,
    dialog: Signal<Option<DialogKind>>,
    tree: Option<TreeRefresh>,
    problem: Signal<Option<String>>,
    on_close: EventHandler<()>,
    action: Act,
    typed: String,
}

impl Context {
    /// Say that the tree's rows have changed, and put the menu away.
    fn done(mut self) {
        if let Some(tree) = self.tree.as_mut() {
            tree.again();
        }
        self.on_close.call(());
    }

    fn failed(mut self, error: impl std::fmt::Display) {
        self.problem.set(Some(error.to_string()));
    }
}

/// Do what was chosen.
fn perform(mut context: Context) {
    let table = context.of.table();
    let chosen = context.target.item();

    match context.action.clone() {
        Act::NewItem => {
            match context.of {
                TreeOf::Recipes => open(
                    context.classic,
                    &mut context.dialog,
                    context.navigator,
                    DialogKind::Recipe { id: None },
                    Route::NewRecipe {},
                ),
                TreeOf::Catalogue(which) => open(
                    context.classic,
                    &mut context.dialog,
                    context.navigator,
                    DialogKind::Editor {
                        title: format!("New {}", which.singular()),
                        table: table.to_owned(),
                        editing: Editing::New,
                        fixed: Vec::new(),
                    },
                    Route::NewEntry { which },
                ),
            }
            context.on_close.call(());
        }
        Act::Edit => {
            let Some(id) = chosen else { return };
            match context.of {
                TreeOf::Recipes => open(
                    context.classic,
                    &mut context.dialog,
                    context.navigator,
                    DialogKind::Recipe { id: Some(id) },
                    Route::EditRecipe { id },
                ),
                TreeOf::Catalogue(which) => open(
                    context.classic,
                    &mut context.dialog,
                    context.navigator,
                    DialogKind::Editor {
                        title: format!("Edit {}", which.singular()),
                        table: table.to_owned(),
                        editing: Editing::Existing(id),
                        fixed: Vec::new(),
                    },
                    Route::EditEntry { which, id },
                ),
            }
            context.on_close.call(());
        }
        Act::AddToRecipe => {
            let (Some(id), Some(recipe), Some(kind)) = (chosen, context.open_recipe, context.of.ingredient()) else {
                return;
            };
            // The addition's own table, with both ends of it already decided: which recipe, from
            // the pane, and which ingredient, from the row that was clicked.
            open(
                context.classic,
                &mut context.dialog,
                context.navigator,
                DialogKind::Editor {
                    title: t!("add-thing", thing = kind.singular()),
                    table: kind.table().to_owned(),
                    editing: Editing::New,
                    fixed: vec![
                        ("recipe_id".to_owned(), Value::from(recipe)),
                        (format!("{table}_id"), Value::from(id)),
                    ],
                },
                Route::AddToRecipe { recipe, kind },
            );
            context.on_close.call(());
        }
        Act::NewStockPurchase => {
            let Some(kind) = context.of.stock() else { return };
            match chosen {
                Some(ingredient) => context.navigator.push(Route::BuyFor { kind, ingredient }),
                None => context.navigator.push(Route::Buy { kind }),
            };
            context.on_close.call(());
        }
        Act::ShowStockPurchases => {
            context.navigator.push(Route::Inventory {});
            context.on_close.call(());
        }
        Act::Transfer => {
            context.navigator.push(Route::Transfer {});
            context.on_close.call(());
        }
        Act::NewFolder => {
            let name = context.typed.trim().trim_matches('/').to_owned();
            if name.is_empty() {
                context.failed("give the folder a name");
                return;
            }
            let path = match context.target.parent() {
                Some(parent) if !parent.is_empty() => format!("{parent}/{name}"),
                _ => name,
            };
            let client = context.client.clone();
            spawn(async move {
                match client.ensure_folder(table, &path).await {
                    Ok(_) => context.done(),
                    Err(error) => context.failed(error),
                }
            });
        }
        Act::Rename => {
            let name = context.typed.trim().to_owned();
            if name.is_empty() {
                context.failed("give it a name");
                return;
            }
            // A folder's path is rebuilt from its name and its parent, so renaming one is a
            // change to that one row and every path below it follows.
            let (table, id) = match &context.target {
                Target::Item { id, .. } => (table.to_owned(), *id),
                Target::Folder { id, .. } => (context.of.folder_table(), *id),
                Target::Nothing => return,
            };
            let client = context.client.clone();
            spawn(async move {
                let outcome = async {
                    let table = table.as_str();
                    let mut row = client.row(table, id).await?;
                    row.insert("name".to_owned(), Value::from(name));
                    client.put_row(table, id, &row).await
                }
                .await;
                match outcome {
                    Ok(_) => context.done(),
                    Err(error) => context.failed(error),
                }
            });
        }
        Act::Copy => {
            let Some(id) = chosen else { return };
            let client = context.client.clone();
            let recipes = matches!(context.of, TreeOf::Recipes);
            spawn(async move {
                let outcome =
                    if recipes { client.copy_recipe(id).await.map(|_| ()) } else { copy_row(&client, table, id).await };
                match outcome {
                    Ok(()) => context.done(),
                    Err(error) => context.failed(error),
                }
            });
        }
        Act::Delete => {
            let client = context.client.clone();
            let (table, id, recipes) = match &context.target {
                Target::Item { id, .. } => (table.to_owned(), *id, matches!(context.of, TreeOf::Recipes)),
                Target::Folder { id, .. } => (context.of.folder_table(), *id, false),
                Target::Nothing => return,
            };
            spawn(async move {
                let outcome =
                    if recipes { client.remove_recipe(id).await } else { client.delete_row(&table, id).await };
                match outcome {
                    Ok(()) => context.done(),
                    Err(error) => context.failed(error),
                }
            });
        }
        Act::SetForRecipe => {
            let (Some(id), Some(recipe)) = (chosen, context.open_recipe) else { return };
            let client = context.client.clone();
            let of = context.of;
            spawn(async move {
                let outcome = async {
                    let mut row = client.recipe(recipe).await?.row;
                    match of {
                        TreeOf::Catalogue(Which::Styles) => row.style_id = Some(id),
                        TreeOf::Catalogue(Which::Equipments) => row.equipment_id = Some(id),
                        TreeOf::Catalogue(Which::Mashes) => row.mash_id = Some(id),
                        TreeOf::Catalogue(Which::Boils) => row.boil_id = Some(id),
                        TreeOf::Catalogue(Which::Fermentations) => row.fermentation_id = Some(id),
                        _ => return Ok(()),
                    }
                    client.update_recipe(recipe, &row).await.map(|_| ())
                }
                .await;
                match outcome {
                    Ok(()) => context.done(),
                    Err(error) => context.failed(error),
                }
            });
        }
        Act::Snapshot => {
            let Some(id) = chosen else { return };
            let client = context.client.clone();
            spawn(async move {
                match client.snapshot(id).await {
                    Ok(_) => context.done(),
                    Err(error) => context.failed(error),
                }
            });
        }
        Act::Snapshots { show } => {
            let client = context.client.clone();
            spawn(async move {
                // Only this choice is sent; the server merges it with the rest, so pressing
                // it does not put back whatever another screen has changed meanwhile.
                let mut changes = serde_json::Map::new();
                changes.insert("show_snapshots".to_owned(), Value::from(show));
                let outcome = client.amend_preferences(&changes).await;
                match outcome {
                    Ok(_) => context.done(),
                    Err(error) => context.failed(error),
                }
            });
        }
        Act::BrewIt => {
            let Some(id) = chosen else { return };
            let client = context.client.clone();
            let navigator = context.navigator;
            spawn(async move {
                match client.brew(id).await {
                    Ok(_) => {
                        navigator.push(Route::Recipe { id });
                        context.done();
                    }
                    Err(error) => context.failed(error),
                }
            });
        }
    }
}

/// Copy one row of a catalogue, as `NamedEntity`'s copy constructor does: everything but the key,
/// and the next name in the series.
async fn copy_row(client: &Client, table: &str, id: i32) -> Result<(), crate::client::ApiError> {
    let taken: Vec<String> = client
        .rows(table)
        .await?
        .into_iter()
        .filter(|row| !row.get("deleted").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|row| row.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();

    let mut row: Map<String, Value> = client.row(table, id).await?;
    let name = bt_model::naming::unused_name(row.get("name").and_then(Value::as_str).unwrap_or_default(), &taken);
    row.remove("id");
    row.insert("name".to_owned(), Value::from(name));
    client.post_row(table, &row).await.map(|_| ())
}
