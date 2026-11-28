// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/icon.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from resources.qrc (images/) and ui/mainWindow.ui

//! The icons, copied verbatim from the Qt application's `images/`.
//!
//! Referenced through `asset!`, so Dioxus bundles and hashes them exactly as it does the
//! stylesheet.  The icons are coloured SVGs with fixed fills, so they read the same in light and
//! dark mode rather than recolouring with the theme -- deliberately faithful to Qt.

use dioxus::prelude::*;

use super::Which;
use super::tools::Tool;

/// The wide "Brewtarget" wordmark shown above the classic tree strip.
pub fn wordmark() -> Asset {
    asset!("/assets/icons/title.svg")
}

/// The square logo mark: the header and the browser favicon.
pub fn logo() -> Asset {
    asset!("/assets/icons/brewtarget.svg")
}

/// The folder icon used by tree nodes.
pub fn folder() -> Asset {
    asset!("/assets/icons/folder.png")
}

/// The icon for one tree-strip tab.  The Recipes tab uses [`logo`] instead, so callers handle that.
pub fn tree_tab(which: Which) -> Asset {
    match which {
        Which::Fermentables => asset!("/assets/icons/smallBarley.svg"),
        Which::Hops => asset!("/assets/icons/smallHop.svg"),
        Which::Miscs => asset!("/assets/icons/smallQuestion.svg"),
        Which::Yeasts => asset!("/assets/icons/smallYeast.svg"),
        Which::Waters => asset!("/assets/icons/smallWater.svg"),
        Which::Styles => asset!("/assets/icons/smallStyle.svg"),
        Which::Equipments => asset!("/assets/icons/smallKettle.svg"),
        Which::Mashes => asset!("/assets/icons/iconMash.svg"),
        Which::Boils => asset!("/assets/icons/iconBoil.svg"),
        Which::Fermentations => asset!("/assets/icons/iconFermentation.svg"),
    }
}

/// The icon for a tool.
pub fn tool(tool: Tool) -> Asset {
    match tool {
        Tool::StrikeWater => asset!("/assets/icons/smallWater.svg"),
        Tool::Refractometer => asset!("/assets/icons/refractometer.svg"),
        Tool::Hydrometer => asset!("/assets/icons/hydrometer.svg"),
        Tool::Alcohol => asset!("/assets/icons/iconAlcoholPct.svg"),
        Tool::Priming => asset!("/assets/icons/bubbles.svg"),
        Tool::PitchRate => asset!("/assets/icons/yeastVial.svg"),
        Tool::UnitConversion => asset!("/assets/icons/convert.svg"),
    }
}

/// A named icon for a menu or toolbar entry, where one is needed outside the tables above.
pub fn named(name: &'static str) -> Asset {
    match name {
        "new" => asset!("/assets/icons/smallPlus.svg"),
        "delete" => asset!("/assets/icons/smallMinus.svg"),
        "inventory" => asset!("/assets/icons/iconInventory.svg"),
        "options" => asset!("/assets/icons/preferences-other.png"),
        "timers" => asset!("/assets/icons/clock.svg"),
        "scale" => asset!("/assets/icons/kbruch.png"),
        "correct-og" => asset!("/assets/icons/iconGravityCorrection.svg"),
        "duplicate" => asset!("/assets/icons/edit-copy.png"),
        "copy-text" => asset!("/assets/icons/clipboard.svg"),
        "brew" => asset!("/assets/icons/grain2glass.svg"),
        "ancestors" => asset!("/assets/icons/merge.png"),
        "import" => asset!("/assets/icons/smallArrow.svg"),
        "about" => asset!("/assets/icons/help-contents.png"),
        _ => asset!("/assets/icons/brewtarget.svg"),
    }
}

/// An icon image, sized and alt-tagged.
#[component]
pub fn Icon(src: Asset, alt: &'static str, #[props(default = "1rem")] size: &'static str) -> Element {
    rsx! {
        img { class: "bt-icon-img", src: "{src}", alt: "{alt}", style: "width:{size};height:{size}" }
    }
}
