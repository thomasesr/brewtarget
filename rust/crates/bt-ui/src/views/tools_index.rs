// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/tools_index.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The calculators and timers, as a list of links for a small screen.

use dioxus::prelude::*;

use crate::t;

use super::icon;
use super::tools::Tool;
use crate::route::Route;

#[component]
pub fn ToolsIndex() -> Element {
    rsx! {
        h2 { {t!("nav-tools")} }
        ul { class: "bt-index",
            for tool in Tool::ALL {
                li { key: "{tool}",
                    Link { to: Route::Tools { tool }, class: "bt-index-item",
                        icon::Icon { src: icon::tool(tool), alt: tool.title(), size: "1.25rem" }
                        "{tool.title()}"
                    }
                }
            }
            li {
                Link { to: Route::Timers {}, class: "bt-index-item",
                    icon::Icon { src: icon::named("timers"), alt: t!("nav-timers"), size: "1.25rem" }
                    {t!("nav-timers")}
                }
            }
        }
    }
}
