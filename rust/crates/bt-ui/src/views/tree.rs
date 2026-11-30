// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/tree.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/trees/RecipeTreeModel.cpp, src/trees/TreeModelBase.cpp and src/trees/TreeNode.cpp

//! A folder tree with the columns the Qt tree shows.
//!
//! The Qt application files recipes and ingredients into folders and shows them as a multi-column
//! tree: the name, then a few columns that differ per kind of thing (snapshots and style for
//! recipes, batch size for equipment, and so on).  Clicking a heading sorts by that column.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use bt_model::tables::RecipeRow;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use crate::t;
use serde_json::{Map, Value};

use crate::client::Folder;
use crate::route::Route;

use super::Which;
use super::context::{Target, TreeContextMenu, TreeOf};
use super::format::{NOTHING, text};
use super::table::{Align, Column, Sort};

/// One node of a tree: a folder, or a thing filed in one.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeNode {
    pub id: i32,
    pub label: String,
    /// The values of the columns beyond the name; empty for a folder.
    pub cells: Vec<String>,
    /// `Some` for a leaf that opens something; `None` for a folder.
    pub link: Option<Route>,
    /// A folder's own path; for a leaf, the path of the folder it is filed in.  What the context
    /// menu needs to make a new folder in the right place.
    pub path: Option<String>,
    pub children: Vec<TreeNode>,
}

/// A leaf filed in a folder: a thing the tree links to, with its column values.
struct Leaf {
    id: i32,
    folder_id: Option<i32>,
    label: String,
    link: Route,
    cells: Vec<String>,
}

/// Folders, with the leaves filed in them, as a nested tree.
fn folder_tree(folders: &[Folder], leaves: &[Leaf]) -> Vec<TreeNode> {
    let id_by_path: BTreeMap<&str, i32> = folders.iter().map(|folder| (folder.path.as_str(), folder.id)).collect();
    let name_of: BTreeMap<i32, &str> = folders.iter().map(|folder| (folder.id, folder.name.as_str())).collect();
    let path_of: BTreeMap<i32, &str> = folders.iter().map(|folder| (folder.id, folder.path.as_str())).collect();

    let mut folder_children: BTreeMap<Option<i32>, Vec<i32>> = BTreeMap::new();
    for folder in folders {
        let parent = folder.path.rsplit_once('/').and_then(|(prefix, _)| id_by_path.get(prefix)).copied();
        folder_children.entry(parent).or_default().push(folder.id);
    }

    let mut leaves_in: BTreeMap<Option<i32>, Vec<&Leaf>> = BTreeMap::new();
    for leaf in leaves {
        leaves_in.entry(leaf.folder_id).or_default().push(leaf);
    }

    fn build(
        parent: Option<i32>,
        folder_children: &BTreeMap<Option<i32>, Vec<i32>>,
        leaves_in: &BTreeMap<Option<i32>, Vec<&Leaf>>,
        name_of: &BTreeMap<i32, &str>,
        path_of: &BTreeMap<i32, &str>,
    ) -> Vec<TreeNode> {
        let mut nodes = Vec::new();
        if let Some(leaves) = leaves_in.get(&parent) {
            for leaf in leaves {
                nodes.push(TreeNode {
                    id: leaf.id,
                    label: leaf.label.clone(),
                    cells: leaf.cells.clone(),
                    link: Some(leaf.link.clone()),
                    path: parent.and_then(|folder| path_of.get(&folder)).map(|path| (*path).to_owned()),
                    children: Vec::new(),
                });
            }
        }
        if let Some(ids) = folder_children.get(&parent) {
            for id in ids {
                let children = build(Some(*id), folder_children, leaves_in, name_of, path_of);
                nodes.push(TreeNode {
                    id: *id,
                    label: name_of.get(id).copied().unwrap_or_default().to_owned(),
                    cells: Vec::new(),
                    link: None,
                    path: path_of.get(id).map(|path| (*path).to_owned()),
                    children,
                });
            }
        }
        nodes.sort_by_key(|left| left.label.to_lowercase());
        nodes
    }

    build(None, &folder_children, &leaves_in, &name_of, &path_of)
}

/// The columns a recipe's tree shows, beyond the name.
pub fn recipe_columns() -> Vec<Column> {
    vec![Column::number("context-snapshots"), Column::text("extras-date-created"), Column::text("kind-style")]
}

/// How many ancestors each recipe has, by walking the `ancestor_id` chains.
pub fn ancestor_counts(rows: &[RecipeRow]) -> BTreeMap<i32, usize> {
    let id_to_ancestor: BTreeMap<i32, i32> =
        rows.iter().filter_map(|row| row.ancestor_id.map(|ancestor| (row.id, ancestor))).collect();
    let mut counts = BTreeMap::new();
    for row in rows {
        let mut count = 0;
        let mut current = row.ancestor_id;
        let mut seen = BTreeSet::new();
        while let Some(ancestor) = current {
            if !seen.insert(ancestor) {
                break;
            }
            count += 1;
            current = id_to_ancestor.get(&ancestor).copied();
        }
        counts.insert(row.id, count);
    }
    counts
}

/// The recipe tree: folders, with recipes (with their snapshots, date and style) under them.
pub fn recipe_tree(
    folders: &[Folder],
    recipes: &[RecipeRow],
    snapshots: &BTreeMap<i32, usize>,
    style_names: &BTreeMap<i32, String>,
) -> Vec<TreeNode> {
    let leaves: Vec<Leaf> = recipes
        .iter()
        .map(|recipe| Leaf {
            id: recipe.id,
            folder_id: recipe.contained_in_folder_id,
            label: recipe.name.clone().unwrap_or_else(|| format!("#{}", recipe.id)),
            link: Route::Recipe { id: recipe.id },
            cells: vec![
                snapshots.get(&recipe.id).copied().unwrap_or(0).to_string(),
                recipe.date.map(|date| date.to_string()).unwrap_or_else(|| NOTHING.to_owned()),
                recipe
                    .style_id
                    .and_then(|style| style_names.get(&style))
                    .cloned()
                    .unwrap_or_else(|| NOTHING.to_owned()),
            ],
        })
        .collect();
    folder_tree(folders, &leaves)
}

/// What kind of value a catalogue column holds.
#[derive(Clone, Copy)]
enum CellKind {
    Text,
    Number,
    Enum,
}

/// The columns a catalogue's tree shows: header, the JSON field behind it, and how it is read.
fn catalogue_specs(which: Which) -> Vec<(&'static str, &'static str, CellKind)> {
    use CellKind::*;
    match which {
        Which::Equipments => {
            vec![("tree-pre-boil-size", "kettle_boil_size_l", Number), ("print-batch-size", "fv_batch_size_l", Number)]
        }
        Which::Mashes => vec![("tree-grain-temp", "grain_temp", Number), ("tree-sparge-temp", "sparge_temp", Number)],
        Which::Boils => vec![("tree-pre-boil-size", "pre_boil_size_l", Number)],
        Which::Fermentations => vec![("tree-description", "description", Text)],
        Which::Fermentables => vec![("tree-type", "ftype", Enum), ("figure-color", "color_lovibond", Number)],
        Which::Hops => {
            vec![("tree-type", "form", Enum), ("tree-alpha", "alpha_pct", Number), ("tree-origin", "origin", Text)]
        }
        Which::Miscs => vec![("tree-type", "mtype", Enum)],
        Which::Yeasts => {
            vec![
                ("tree-laboratory", "laboratory", Text),
                ("tree-product-id", "product_id", Text),
                ("tree-type", "ytype", Enum),
                ("tree-form", "form", Enum),
            ]
        }
        Which::Waters => {
            vec![
                ("water-ca", "calcium", Number),
                ("tree-hco3", "bicarbonate", Number),
                ("tree-so4", "sulfate", Number),
                ("water-cl", "chloride", Number),
                ("water-na", "sodium", Number),
                ("water-mg", "magnesium", Number),
                ("pH", "ph", Number),
            ]
        }
        Which::Styles => {
            vec![
                ("tree-category", "category", Text),
                ("tree-number", "category_number", Text),
                ("tree-letter", "style_letter", Text),
                ("tree-guide", "style_guide", Text),
            ]
        }
    }
}

/// The columns a catalogue's tree shows, beyond the name.
pub fn catalogue_columns(which: Which) -> Vec<Column> {
    catalogue_specs(which)
        .into_iter()
        .map(|(header, _, kind)| match kind {
            CellKind::Number => Column::number(header),
            _ => Column::text(header),
        })
        .collect()
}

/// One cell of a catalogue row, formatted the way its column is read.
fn cell_text(value: Option<&Value>, kind: CellKind) -> String {
    match (kind, value) {
        (_, None) | (_, Some(Value::Null)) => NOTHING.to_owned(),
        (CellKind::Enum, Some(Value::String(code))) => {
            if code.is_empty() {
                NOTHING.to_owned()
            } else {
                code.split('_')
                    .map(|word| {
                        let mut characters = word.chars();
                        match characters.next() {
                            Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
        (CellKind::Number, Some(Value::Number(n))) => n.to_string(),
        (CellKind::Text, Some(Value::String(s))) => text(Some(s)),
        (_, Some(Value::Bool(b))) => {
            if *b {
                t!("classic-yes").to_owned()
            } else {
                t!("common-no").to_owned()
            }
        }
        (_, Some(other)) => other.to_string(),
    }
}

/// One catalogue's tree: folders, with the rows of the table filed in them.
pub fn catalogue_tree(which: Which, folders: &[Folder], rows: &[Map<String, Value>]) -> Vec<TreeNode> {
    let specs = catalogue_specs(which);
    let leaves: Vec<Leaf> = rows
        .iter()
        .filter(|row| !row.get("deleted").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|row| {
            let id = i32::try_from(row.get("id")?.as_i64()?).ok()?;
            let folder_id =
                row.get("contained_in_folder_id").and_then(Value::as_i64).and_then(|id| i32::try_from(id).ok());
            let name = row.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
            Some(Leaf {
                id,
                folder_id,
                label: if name.is_empty() { format!("#{id}") } else { name },
                link: Route::EditEntry { which, id },
                cells: specs.iter().map(|(_, field, kind)| cell_text(row.get(*field), *kind)).collect(),
            })
        })
        .collect();
    folder_tree(folders, &leaves)
}

/// The number a cell starts with, where it is one -- for sorting quantities as numbers.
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

/// Sort every level of the tree by the chosen column.
fn sort_nodes(nodes: &mut [TreeNode], sort: Option<Sort>, numeric: bool) {
    for node in nodes.iter_mut() {
        sort_nodes(&mut node.children, sort, numeric);
    }
    let Some(sort) = sort else { return };
    nodes.sort_by(|left, right| {
        let ordering = match (left.cells.get(sort.column), right.cells.get(sort.column)) {
            (Some(left), Some(right)) => {
                if numeric {
                    match (leading_number(left), leading_number(right)) {
                        (Some(left), Some(right)) => left.partial_cmp(&right).unwrap_or(Ordering::Equal),
                        (Some(_), None) => Ordering::Less,
                        (None, Some(_)) => Ordering::Greater,
                        (None, None) => left.cmp(right),
                    }
                } else {
                    left.cmp(right)
                }
            }
            // Folders have no cells: they sort after leaves, by name.
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => left.label.cmp(&right.label),
        };
        if sort.descending { ordering.reverse() } else { ordering }
    });
}

/// Whether the chosen column sorts as a number rather than as text.
fn column_is_numeric(columns: &[Column], sort: Sort) -> bool {
    if sort.column == 0 { false } else { columns.get(sort.column - 1).is_some_and(|column| column.align == Align::End) }
}

fn toggle_sort(sort: &mut Signal<Option<Sort>>, column: usize) {
    let next = match sort() {
        Some(current) if current.column == column => Sort { column, descending: !current.descending },
        _ => Sort { column, descending: false },
    };
    sort.set(Some(next));
}

/// How wide the name column starts out, in pixels, before anyone drags it.
const NAME_WIDTH: f64 = 190.0;
/// How wide a column beyond the name starts out.
const CELL_WIDTH: f64 = 90.0;
/// No column may be dragged narrower than this, or it could not be grabbed again.
const MIN_WIDTH: f64 = 36.0;

/// A column being resized: which one, where the pointer went down, and how wide it was then.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Resize {
    column: usize,
    start_x: f64,
    start_width: f64,
}

/// The arrow a heading carries when the tree is sorted by it.
fn sort_mark(sort: Option<Sort>, column: usize) -> &'static str {
    match sort {
        Some(current) if current.column == column => {
            if current.descending {
                "▾"
            } else {
                "▴"
            }
        }
        _ => "",
    }
}

/// The width each column is drawn at: what it was dragged to, or its starting width.
fn widths_now(widths: &[f64], count: usize, name: f64) -> Vec<f64> {
    (0..=count)
        .map(|column| widths.get(column).copied().unwrap_or(if column == 0 { name } else { CELL_WIDTH }))
        .collect()
}

/// How wide the name column has to be for the longest name in the tree to fit, which is what
/// `TreeViewBase`'s `resizeColumnToContents(0)` does before anyone has dragged anything.  There is
/// no text metric to ask here, so this is the width of an average character times the longest
/// label, plus the expander and the indentation the deepest row carries.
fn fit_name(nodes: &[TreeNode], depth: usize) -> f64 {
    let mut widest: f64 = 0.0;
    for node in nodes {
        let text = node.label.chars().count() as f64 * 7.2;
        widest = widest.max(text + (depth * 16) as f64);
        widest = widest.max(fit_name(&node.children, depth + 1));
    }
    (widest + 44.0).clamp(NAME_WIDTH, 420.0)
}

/// Where a tree's column widths are kept between visits.  The Qt application saves its header
/// state in `QSettings` (`StockManagerBase::saveUiState`); a browser's equivalent is its own
/// storage, which keeps a drag from costing a round trip to the server.
fn storage_key(key: &str) -> String {
    format!("bt.tree.{key}.widths")
}

/// The widths this tree was last left at.
fn remembered(key: &str) -> Vec<f64> {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.local_storage().ok().flatten())
            .and_then(|store| store.get_item(&storage_key(key)).ok().flatten())
            .and_then(|text| serde_json::from_str::<Vec<f64>>(&text).ok())
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = storage_key(key);
        Vec::new()
    }
}

/// Keep the widths a drag has left behind.
fn remember(key: &str, widths: &[f64]) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(store) = web_sys::window().and_then(|window| window.local_storage().ok().flatten())
            && let Ok(text) = serde_json::to_string(widths)
        {
            let _ = store.set_item(&storage_key(key), &text);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (key, widths);
    }
}

/// A nested tree with a column header, folders expandable, leaves clickable.
///
/// The header works as `QHeaderView` does: clicking a heading sorts by that column and clicking it
/// again turns the sort round, and the divider at a heading's right edge drags to set the column's
/// width.  Widths are held here rather than in CSS so that every row lines up with the header,
/// including the deeper ones -- the indentation goes inside the name column, not in front of the
/// whole row.
#[component]
pub fn Tree(kind: String, of: TreeOf, columns: Vec<Column>, nodes: Vec<TreeNode>) -> Element {
    let expanded = use_signal(BTreeSet::<i32>::new);
    // Where the right-click landed, and on what.  `TreeViewBase` keeps the same two things.
    let mut menu = use_signal(|| Option::<(f64, f64, Target)>::None);
    let mut sort = use_signal(|| Option::<Sort>::None);
    let stored = kind.clone();
    let mut widths = use_signal(move || remembered(&stored));
    let mut resize = use_signal(|| Option::<Resize>::None);

    let mut sorted = nodes;
    if let Some(current) = sort() {
        sort_nodes(&mut sorted, Some(current), column_is_numeric(&columns, current));
    }

    // Column widths are kept at their natural size and drawn at the classic theme's scale, so
    // that a scaled-up frame does not clip the text the columns were sized around.
    let scale = try_consume_context::<crate::theme::ThemeState>().map(|state| state.scale()).unwrap_or(1.0);
    let current = widths_now(&widths(), columns.len(), fit_name(&sorted, 0));
    let drawn: Vec<f64> = current.iter().map(|width| width * scale).collect();
    let name_width = drawn[0];
    let name_mark = sort_mark(sort(), 0);

    // Dragging a divider starts from the widths as drawn, so that a column nobody has touched
    // keeps the width it was shown at rather than jumping to zero.
    let settled = current.clone();

    rsx! {
        div {
            class: "bt-tree",
            // Right-clicking the empty part of the tree still offers the menu: `showContextMenu`
            // says so, because otherwise "that, eg, can make it hard to create folders at root
            // level".
            //
            // Both the press and the `contextmenu` that follows it open the menu, and both stop
            // the browser putting its own menu up.  One would do on a desktop browser; the pair
            // is what makes the right button work the same way wherever the press is reported
            // and the menu is asked for separately.
            onmousedown: move |event| {
                if event.data().trigger_button() != Some(MouseButton::Secondary) {
                    return;
                }
                event.prevent_default();
                let at = event.data().client_coordinates();
                menu.set(Some((at.x, at.y, Target::Nothing)));
            },
            oncontextmenu: move |event| {
                event.prevent_default();
                let at = event.data().client_coordinates();
                menu.set(Some((at.x, at.y, Target::Nothing)));
            },
            div { class: "bt-tree-header", role: "row",
                div { class: "bt-tree-name", style: "width: {name_width}px",
                    button {
                        r#type: "button",
                        class: "bt-tree-heading",
                        onclick: move |_| toggle_sort(&mut sort, 0),
                        {t!("common-name")}
                        span { class: "bt-sort", "{name_mark}" }
                    }
                    Grip { column: 0, start: settled.clone(), scale, widths, resize }
                }
                for (index, column) in columns.iter().enumerate() {
                    div {
                        key: "{index}",
                        class: if column.align == Align::End { "bt-tree-cell bt-number" } else { "bt-tree-cell" },
                        style: "width: {drawn[index + 1]}px",
                        button {
                            r#type: "button",
                            class: "bt-tree-heading",
                            onclick: move |_| toggle_sort(&mut sort, index + 1),
                            {crate::i18n::message(column.header)}
                            span { class: "bt-sort", "{sort_mark(sort(), index + 1)}" }
                        }
                        Grip { column: index + 1, start: settled.clone(), scale, widths, resize }
                    }
                }
            }
            for node in sorted {
                NodeView {
                    key: "{node.id}",
                    node,
                    depth: 0,
                    columns: columns.clone(),
                    widths: drawn.clone(),
                    scale,
                    expanded,
                    menu,
                }
            }
        }
        if let Some((x, y, target)) = menu() {
            TreeContextMenu { of, x, y, target, on_close: move |_| menu.set(None) }
        }
        // The sheet that follows the pointer while a divider is dragged.  It stays in the page
        // and is only shown while a drag is on: a listener on an element created half way
        // through the gesture does not reliably see the release that ends it.
        div {
            class: if resize().is_some() { "bt-drag-overlay bt-dragging" } else { "bt-drag-overlay" },
            onpointermove: move |event| {
                let Some(active) = resize() else { return };
                let x = event.data().client_coordinates().x;
                // The pointer moves in screen pixels; the width it sets is the natural one.
                let wide = (active.start_width + (x - active.start_x) / scale.max(0.1)).max(MIN_WIDTH);
                let mut all = widths();
                if all.len() > active.column {
                    all[active.column] = wide;
                    widths.set(all);
                }
            },
            onpointerup: move |_| {
                if resize().is_some() {
                    remember(&kind, &widths());
                    resize.set(None);
                }
            },
            onpointercancel: move |_| resize.set(None),
        }
    }
}

/// The divider at a heading's right edge, which drags to set that column's width.
#[component]
fn Grip(
    column: usize,
    start: Vec<f64>,
    scale: f64,
    widths: Signal<Vec<f64>>,
    resize: Signal<Option<Resize>>,
) -> Element {
    let mut widths = widths;
    let mut resize = resize;
    rsx! {
        div {
            class: "bt-grip",
            role: "separator",
            aria_orientation: "vertical",
            onpointerdown: move |event| {
                event.stop_propagation();
                // Settle every column at the width it is drawn at, so the dragged one can be
                // indexed and the others do not move while it is dragged.
                widths.set(start.clone());
                resize
                    .set(
                        Some(Resize {
                            column,
                            start_x: event.data().client_coordinates().x,
                            // Where the pointer started, in the same screen pixels the move reports.
                            start_width: start.get(column).copied().unwrap_or(CELL_WIDTH),
                        }),
                    );
            },
        }
    }
}

#[component]
fn NodeView(
    node: TreeNode,
    depth: usize,
    columns: Vec<Column>,
    widths: Vec<f64>,
    scale: f64,
    expanded: Signal<BTreeSet<i32>>,
    menu: Signal<Option<(f64, f64, Target)>>,
) -> Element {
    let mut menu = menu;
    let id = node.id;
    let label = node.label;
    let cells = node.cells;
    let link = node.link;
    let node_path = node.path;
    let children = node.children;
    let open = expanded().contains(&id);
    let has_children = !children.is_empty();
    let name_width = widths.first().copied().unwrap_or(NAME_WIDTH);
    let indent = depth as f64 * 16.0 * scale;
    // What a right-click on this row is a right-click on: one of the tree's own things, or a
    // folder.  A folder has no link, which is what tells the two apart.
    let target = match (&link, &node_path) {
        (Some(_), folder) => Target::Item { id, label: label.clone(), folder: folder.clone() },
        (None, Some(path)) => Target::Folder { id, name: label.clone(), path: path.clone() },
        (None, None) => Target::Nothing,
    };

    rsx! {
        div { class: "bt-tree-node",
            div {
                class: "bt-tree-row",
                onmousedown: {
                    let target = target.clone();
                    move |event: MouseEvent| {
                        if event.data().trigger_button() != Some(MouseButton::Secondary) {
                            return;
                        }
                        event.prevent_default();
                        event.stop_propagation();
                        let at = event.data().client_coordinates();
                        menu.set(Some((at.x, at.y, target.clone())));
                    }
                },
                oncontextmenu: move |event: MouseEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    let at = event.data().client_coordinates();
                    menu.set(Some((at.x, at.y, target.clone())));
                },
                // The indentation belongs to the name column, so that every other column lines up
                // with its heading however deep the row is.
                div { class: "bt-tree-name", style: "width: {name_width}px; padding-left: {indent}px",
                    if has_children {
                        button {
                            r#type: "button",
                            class: "bt-tree-toggle",
                            aria_label: if open { t!("tree-collapse") } else { t!("tree-expand") },
                            onclick: move |_| {
                                let mut set = expanded();
                                if set.contains(&id) { set.remove(&id); } else { set.insert(id); }
                                expanded.set(set);
                            },
                            if open { "▾" } else { "▸" }
                        }
                    } else {
                        span { class: "bt-tree-toggle" }
                    }
                    if let Some(route) = link {
                        Link { to: route, class: "bt-tree-item", "{label}" }
                    } else {
                        span { class: "bt-tree-item",
                            img { class: "bt-tree-folder", src: "{super::icon::folder()}", alt: "" }
                            "{label}"
                        }
                    }
                }
                for (index, cell) in cells.iter().enumerate() {
                    span {
                        key: "{index}",
                        class: if columns.get(index).is_some_and(|column| column.align == Align::End) { "bt-tree-cell bt-number" } else { "bt-tree-cell" },
                        style: "width: {widths.get(index + 1).copied().unwrap_or(CELL_WIDTH)}px",
                        "{cell}"
                    }
                }
            }
            if open && has_children {
                for child in children {
                    NodeView {
                        key: "{child.id}",
                        node: child,
                        depth: depth + 1,
                        columns: columns.clone(),
                        widths: widths.clone(),
                        scale,
                        expanded,
                        menu,
                    }
                }
            }
        }
    }
}
