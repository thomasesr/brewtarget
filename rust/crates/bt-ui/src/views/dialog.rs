// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/dialog.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Replaces the modal windows of ui/*Editor.ui and the other ui/*.ui dialogs

//! Modal dialogs.
//!
//! The classic theme opens editors and tools as windows over the main screen, the way the Qt
//! application does.  The modern theme navigates to a screen instead, so the two themes differ
//! only in how an action is opened -- the thing inside the dialog is the same either way.
//!
//! One signal, provided at the shell root, says what is open.  Opening something writes to it;
//! the `DialogHost` renders whatever it names.

use dioxus::prelude::*;

use crate::t;
use serde_json::Value;

use super::editor::{Editing, Editor};
use super::steps::StepKind;
use super::{brewlog, inventory, options, recipe_editor, steps, tools};
use crate::route::Route;

/// What is open in the dialog.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogKind {
    /// An editor for one row of one table.
    Editor { title: String, table: String, editing: Editing, fixed: Vec<(String, Value)> },
    /// One of the calculators.
    Tool { tool: tools::Tool },
    /// The inventory.
    Inventory,
    /// The options.
    Options,
    /// The recipe editor: `None` starts one, `Some` changes one.
    Recipe { id: Option<i32> },
    /// A step of a recipe's mash, boil or fermentation schedule.
    Step { recipe: i32, kind: StepKind, editing: Editing },
    /// A brew log entry.
    BrewLog { id: i32, log: Option<i32> },
    /// Which build this is.
    About,
}

/// The dialog state: provided at the shell root, read wherever a dialog is opened.
pub type DialogState = Signal<Option<DialogKind>>;

/// Read the dialog state.
pub fn use_dialog() -> DialogState {
    use_context::<DialogState>()
}

/// The way to open something, whichever theme is showing: a dialog in the classic theme, a
/// navigation in the modern one.  The thing inside is the same either way.
#[component]
pub fn Open(kind: DialogKind, route: Route, class: String, children: Element) -> Element {
    let classic = use_context::<crate::theme::ThemeState>().theme() == "classic";
    let mut dialog = use_dialog();

    if classic {
        rsx! {
            button {
                class: "{class}",
                onclick: move |_| dialog.set(Some(kind.clone())),
                {children}
            }
        }
    } else {
        rsx! {
            Link { to: route, class: "{class}", {children} }
        }
    }
}

/// Provide the dialog state and render whatever is open over the interface it wraps.
///
/// Wrapped around the shell rather than placed beside it, so that every screen is a descendant
/// and can reach the state with [`use_dialog`].
#[component]
pub fn DialogHost(children: Element) -> Element {
    let mut dialog = use_context_provider(|| Signal::new(Option::<DialogKind>::None));

    let overlay = if let Some(kind) = dialog() {
        let (title, body) = render(kind, dialog);
        rsx! {
            div { class: "bt-dialog-backdrop", onclick: move |_| dialog.set(None) }
            div { class: "bt-dialog", role: "dialog", aria_modal: "true",
                div { class: "bt-dialog-title",
                    span { "{title}" }
                    button {
                        r#type: "button",
                        class: "bt-dialog-close",
                        aria_label: t!("dialog-close"),
                        onclick: move |_| dialog.set(None),
                        "×"
                    }
                }
                div { class: "bt-dialog-body", {body} }
            }
        }
    } else {
        rsx! {}
    };

    rsx! {
        {children}
        {overlay}
    }
}

/// What the open dialog shows: a title and its contents.
fn render(kind: DialogKind, mut dialog: DialogState) -> (String, Element) {
    match kind {
        DialogKind::Editor { title, table, editing, fixed } => {
            let body = rsx! {
                Editor {
                    table,
                    editing,
                    fixed,
                    // Saved or abandoned, the way out is the same: close the window.
                    on_done: move |_| dialog.set(None),
                }
            };
            (title, body)
        }
        DialogKind::Tool { tool } => (tool.title().to_owned(), rsx! { tools::Tools { tool } }),
        DialogKind::Inventory => (t!("nav-inventory").to_owned(), rsx! { inventory::Inventory {} }),
        DialogKind::Options => (t!("nav-options").to_owned(), rsx! { options::Options {} }),
        DialogKind::Recipe { id: None } => {
            (t!("classic-new-recipe").to_owned(), rsx! { recipe_editor::New { on_done: move |_| dialog.set(None) } })
        }
        DialogKind::Recipe { id: Some(id) } => {
            (t!("recipe-edit").to_owned(), rsx! { recipe_editor::Edit { id, on_done: move |_| dialog.set(None) } })
        }
        DialogKind::Step { recipe, kind, editing } => {
            let title = match editing {
                Editing::New => kind.add_title(),
                Editing::Existing(_) => kind.edit_title(),
            };
            let body = rsx! {
                steps::StepDialog { recipe, kind, editing, on_done: move |_| dialog.set(None) }
            };
            (title, body)
        }
        DialogKind::BrewLog { id, log } => (
            t!("brewlog-brew-log").to_owned(),
            rsx! { brewlog::BrewLogEditor { id, log, on_done: move |_| dialog.set(None) } },
        ),
        DialogKind::About => (t!("classic-about-brewtarget").to_owned(), rsx! { super::about::About {} }),
    }
}
