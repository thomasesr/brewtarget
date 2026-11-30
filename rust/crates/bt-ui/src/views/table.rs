// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/table.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! A table of rows, and the two states that are not a table of rows.
//!
//! Replaces `BtTableModel` and the `QTableView`s built on it.  A Qt table model answers questions
//! about cells; this is handed the cells already worked out, because the thing being displayed is
//! text either way and keeping it that way means one table component rather than one per row type.

use dioxus::prelude::*;

use crate::t;

use std::collections::BTreeSet;

use super::editor::{Editing, OpenEditor};

/// How a column's values should sit in their cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Names, types, notes.
    Start,
    /// Quantities, so that the digits line up and can be compared down the column.
    End,
}

/// One column: what it is called and how it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// What the heading reads, already in the language on screen.
    ///
    /// Resolved as the column is built rather than as it is drawn, because a column can be
    /// named two ways -- by a message of this interface's own, or by the name `bt-model`
    /// gives the field -- and the drawing should not have to know which.
    pub header: String,
    pub align: Align,
}

impl Column {
    pub fn text(header: &str) -> Self {
        Self { header: crate::i18n::message(header), align: Align::Start }
    }

    pub fn number(header: &str) -> Self {
        Self { header: crate::i18n::message(header), align: Align::End }
    }

    /// A column headed by whatever the application calls that column.
    ///
    /// Preferred over spelling the heading out here: the C++ named these, the names are
    /// extracted from it, and a second set written by hand would be a second thing to keep
    /// in step.  See `format::column_label`.
    pub fn of(table: &str, column: &'static str, align: Align) -> Self {
        Self { header: super::format::column_label(table, column), align }
    }

    pub fn class(&self) -> &'static str {
        match self.align {
            Align::Start => "bt-cell",
            Align::End => "bt-cell bt-number",
        }
    }
}

/// A row, already turned into the text that will be shown.
pub type Cells = Vec<String>;

/// Which column a table is ordered by, and which way round.
///
/// `QSortFilterProxyModel` in the Qt application, which every table there is wrapped in.  A
/// catalogue of four hundred hops is not usable as a fixed list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: usize,
    pub descending: bool,
}

impl Sort {
    /// Clicking a heading sorts by it, and clicking the same heading again turns it round.
    fn toggled(self, column: usize) -> Self {
        if self.column == column {
            Self { column, descending: !self.descending }
        } else {
            Self { column, descending: false }
        }
    }
}

/// The number a cell starts with, where it is one.
///
/// Cells arrive as text, already formatted -- "19.9 L", "3.5%", "–".  Sorting that as text puts
/// 100 before 99, so a column of quantities is read back as a number far enough to compare it.
/// A cell with no number in it sorts after every cell that has one, which is where a dash
/// belongs: "not known" is not "zero".
fn leading_number(cell: &str) -> Option<f64> {
    let trimmed = cell.trim_start();
    let end = trimmed
        .char_indices()
        .take_while(|(index, character)| {
            character.is_ascii_digit() || *character == '.' || ((*character == '-' || *character == '+') && *index == 0)
        })
        .count();
    trimmed[..end].parse().ok()
}

/// Put the rows in the order asked for.
pub fn sorted(mut rows: Vec<(i32, Cells)>, columns: &[Column], sort: Option<Sort>) -> Vec<(i32, Cells)> {
    let Some(sort) = sort else {
        return rows;
    };
    let numeric = columns.get(sort.column).is_some_and(|column| column.align == Align::End);
    rows.sort_by(|left, right| {
        let (left, right) = (
            left.1.get(sort.column).map(String::as_str).unwrap_or_default(),
            right.1.get(sort.column).map(String::as_str).unwrap_or_default(),
        );
        let ordering = if numeric {
            match (leading_number(left), leading_number(right)) {
                (Some(left), Some(right)) => left.partial_cmp(&right).unwrap_or(std::cmp::Ordering::Equal),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }
        } else {
            left.to_lowercase().cmp(&right.to_lowercase())
        };
        if sort.descending { ordering.reverse() } else { ordering }
    });
    rows
}

/// Keep the rows with the typed text somewhere in them.
///
/// Across every column rather than one chosen one: someone typing "saaz" wants the Saaz
/// whichever column it turns out to be in, and someone typing "czech" is searching by origin
/// without having thought of it as a column.
pub fn matching(rows: Vec<(i32, Cells)>, query: &str) -> Vec<(i32, Cells)> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return rows;
    }
    rows.into_iter().filter(|(_, cells)| cells.iter().any(|cell| cell.to_lowercase().contains(&query))).collect()
}

/// A box to narrow a table down with.
#[component]
pub fn Search(query: Signal<String>, label: String) -> Element {
    rsx! {
        div { class: "bt-search",
            label { r#for: "bt-search-box", class: "bt-hidden", "{label}" }
            input {
                id: "bt-search-box",
                r#type: "search",
                placeholder: "{label}",
                value: "{query()}",
                oninput: move |event| query.set(event.value()),
            }
        }
    }
}

/// The heading row, where each heading is the control that sorts by it.
#[component]
pub fn SortableHeadings(
    columns: Vec<Column>,
    sort: Signal<Option<Sort>>,
    trailing: bool,
    #[props(default = false)] selectable: bool,
    #[props(default = false)] all_selected: bool,
    #[props(default)] on_toggle_all: EventHandler<()>,
) -> Element {
    let chosen = sort();
    rsx! {
        tr {
            if selectable {
                th { class: "bt-cell",
                    input {
                        r#type: "checkbox",
                        checked: all_selected,
                        aria_label: t!("table-select-all"),
                        onchange: move |_| on_toggle_all.call(()),
                    }
                }
            }
            for (index , column) in columns.iter().enumerate() {
                th {
                    key: "{index}",
                    class: column.class(),
                    aria_sort: match chosen {
                        Some(chosen) if chosen.column == index => {
                            if chosen.descending { "descending" } else { "ascending" }
                        }
                        _ => "none",
                    },
                    button {
                        r#type: "button",
                        class: "bt-sort",
                        onclick: move |_| {
                            let next = chosen
                                .map(|chosen| chosen.toggled(index))
                                .unwrap_or(Sort { column: index, descending: false });
                            sort.set(Some(next));
                        },
                        "{column.header}"
                        match chosen {
                            Some(chosen) if chosen.column == index => {
                                if chosen.descending { " ▾" } else { " ▴" }
                            }
                            _ => "",
                        }
                    }
                }
            }
            if trailing {
                th { class: "bt-cell", span { class: "bt-hidden", {t!("classic-menu-edit")} } }
            }
        }
    }
}

/// Show a table of cells, or say there are none.
///
/// Plain: no links, no way in.  The ingredient tabs on a recipe use this, because an addition
/// is edited on the recipe rather than on its own.
#[component]
pub fn DataTable(columns: Vec<Column>, rows: Vec<Cells>) -> Element {
    if rows.is_empty() {
        return rsx! { p { class: "bt-empty", {t!("table-nothing-here-yet")} } };
    }

    rsx! {
        div { class: "bt-table-scroll",
            table { class: "bt-table",
                thead {
                    tr {
                        for column in columns.iter() {
                            th { class: column.class(), "{column.header}" }
                        }
                    }
                }
                tbody {
                    for (index, cells) in rows.iter().enumerate() {
                        tr { key: "{index}",
                            for (column, cell) in columns.iter().zip(cells) {
                                td { class: column.class(), "{cell}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Show a catalogue: the same table, with a way into each row and a way to add one.
///
/// Every row is keyed by what it is, so the link into its editor is part of the table rather
/// than something each of the ten catalogues has to remember to add.
///
/// Rows can be ticked and deleted together, as the Qt tree's extended selection lets them be;
/// `refresh` is nudged afterwards so the caller fetches the rows again.
#[component]
pub fn CatalogueTable(
    which: super::Which,
    columns: Vec<Column>,
    rows: Vec<(i32, Cells)>,
    refresh: Signal<u32>,
) -> Element {
    let client = use_context::<crate::Client>();
    let query = use_signal(String::new);
    let sort = use_signal(|| Option::<Sort>::None);
    let mut selected = use_signal(BTreeSet::<i32>::new);
    let mut confirming = use_signal(|| false);
    let add = rsx! {
        OpenEditor { which, editing: Editing::New, class: "bt-primary bt-add", {which.new_title()} }
    };

    if rows.is_empty() {
        // An empty catalogue is a normal state, not a failure: a fresh database has none of
        // anything until the default content is loaded or a file is imported.
        return rsx! {
            p { class: "bt-empty", {t!("table-nothing-here-yet")} }
            div { class: "bt-toolbar", {add} }
        };
    }

    let shown = sorted(matching(rows, &query()), &columns, sort());
    let all_selected = !shown.is_empty() && shown.iter().all(|(id, _)| selected().contains(id));
    let shown_ids: BTreeSet<i32> = shown.iter().map(|(id, _)| *id).collect();

    let toggle_all = move |_| {
        let mut set = selected();
        if all_selected {
            set.clear();
        } else {
            set.extend(shown_ids.iter().copied());
        }
        selected.set(set);
    };

    let delete = move |_| {
        if !confirming() {
            confirming.set(true);
            return;
        }
        let client = client.clone();
        let ids = selected();
        let mut selected = selected;
        let mut confirming = confirming;
        let mut refresh = refresh;
        spawn(async move {
            for id in ids {
                let _ = client.delete_row(which.table(), id).await;
            }
            selected.set(BTreeSet::new());
            confirming.set(false);
            refresh += 1;
        });
    };

    rsx! {
        div { class: "bt-toolbar",
            {add}
            Search { query, label: t!("table-search", what = which.title().to_lowercase()) }
            if !selected().is_empty() {
                if confirming() {
                    span { class: "bt-confirm",
                        {t!("table-delete-many", count = selected().len())}
                        button { r#type: "button", class: "bt-danger", onclick: delete, {t!("classic-yes")} }
                        button { r#type: "button", class: "bt-secondary", onclick: move |_| confirming.set(false), {t!("common-no")} }
                    }
                } else {
                    button { r#type: "button", class: "bt-danger", onclick: delete, {t!("recipes-delete-selected")} }
                }
            }
        }
        if shown.is_empty() {
            p { class: "bt-empty", {t!("table-nothing-matches", query = query())} }
        }
        div { class: "bt-table-scroll",
            table { class: "bt-table",
                thead {
                    SortableHeadings {
                        columns: columns.clone(),
                        sort,
                        trailing: true,
                        selectable: true,
                        all_selected,
                        on_toggle_all: toggle_all,
                    }
                }
                tbody {
                    for (id, cells) in shown.iter().cloned() {
                        tr { key: "{id}",
                            td { class: "bt-cell",
                                input {
                                    r#type: "checkbox",
                                    checked: selected().contains(&id),
                                    aria_label: t!("table-select-row", id = id),
                                    onchange: move |_| {
                                        let mut set = selected();
                                        if !set.remove(&id) { set.insert(id); }
                                        selected.set(set);
                                    },
                                }
                            }
                            for (column, cell) in columns.iter().zip(cells) {
                                td { class: column.class(), "{cell}" }
                            }
                            td { class: "bt-cell",
                                OpenEditor { which, editing: Editing::Existing(id), class: "bt-link", {t!("classic-menu-edit")} }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What to show while an answer is still on its way.
#[component]
pub fn Loading() -> Element {
    rsx! { p { class: "bt-loading", {t!("classic-loading")} } }
}

/// What to show when the server could not answer.
///
/// The message is the server's own where there is one.  Nothing is swallowed: a table that
/// quietly shows nothing when the request failed is indistinguishable from an empty catalogue,
/// and those are very different things to a user wondering where their recipes went.
#[component]
pub fn Failed(message: String) -> Element {
    rsx! {
        p { class: "bt-error", role: "alert",
            {t!("table-could-not-load", message = message)}
        }
    }
}
